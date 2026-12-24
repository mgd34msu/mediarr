//! The log of a whole process: its console, and the stored log from the first event on.
//!
//! A process has one `tracing` subscriber, and it is set up before anything else happens:
//! before the configuration is read, before the database is opened, and so before there is a
//! stored log to write to. [`ProcessLog`] is the one layer of that subscriber.
//!
//! - It makes one record of every event, on the thread that reports it, and making a record
//!   cleanses it. The console line is written from that record, and the same record goes to
//!   the stored log. There is no second way from an event to a target.
//! - Until the stored log is connected, records wait. Connecting hands them over first, in
//!   the order they were reported, so the stored log begins where the process began: a
//!   restore applied at start and the migrations that ran are in it.

use std::io::Write;
use std::sync::{Arc, RwLock};

use tracing_subscriber::layer::{Context, Layer};

use super::{DEFAULT_QUEUE_CAPACITY, Entry, LogLayer, WRITING, is_sql, level_of};
use crate::config::LogLevel;

/// Which records the console shows: a level for everything, and levels for single components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleFilter {
    everything: Option<LogLevel>,
    /// Component and the lowest level shown for it (`None`: nothing), longest name first.
    components: Vec<(String, Option<LogLevel>)>,
}

impl ConsoleFilter {
    /// Shows every record at `level` or above.
    pub fn new(level: LogLevel) -> Self {
        Self { everything: Some(level), components: Vec::new() }
    }

    /// Adds levels written as text: entries separated by commas, each either a level, which
    /// replaces the level for everything, or `component=level` for the records whose logger
    /// starts with `component`. A level is `trace`, `debug`, `info`, `warn`, `error` or `off`.
    ///
    /// Anything else is refused with a message that names the entry: a filter that is not
    /// understood is not ignored.
    pub fn with_directives(mut self, text: &str) -> Result<Self, String> {
        for entry in text.split(',').map(str::trim).filter(|entry| !entry.is_empty()) {
            match entry.split_once('=') {
                None => self.everything = level(entry).map_err(|why| format!("{entry:?}: {why}"))?,
                Some((component, wanted)) => {
                    let component = component.trim();
                    let plain = !component.is_empty()
                        && component
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-'));
                    if !plain {
                        return Err(format!(
                            "{entry:?}: {component:?} is not the name of a component such as mediarr_core::logs"
                        ));
                    }
                    let wanted = level(wanted).map_err(|why| format!("{entry:?}: {why}"))?;
                    self.components.retain(|(name, _)| name != component);
                    self.components.push((component.to_string(), wanted));
                }
            }
        }
        self.components.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        Ok(self)
    }

    /// Whether a record of this logger and level is shown. The longest component name the
    /// logger starts with decides; without one, the level for everything does.
    pub fn shows(&self, logger: &str, level: LogLevel) -> bool {
        let lowest = self
            .components
            .iter()
            .find(|(component, _)| logger.starts_with(component.as_str()))
            .map_or(self.everything, |(_, lowest)| *lowest);
        lowest.is_some_and(|lowest| level >= lowest)
    }

    /// Whether the text named a component this logger belongs to.
    fn names(&self, logger: &str) -> bool {
        self.components.iter().any(|(component, _)| logger.starts_with(component.as_str()))
    }

    /// Whether a record of this level is shown for any logger at all.
    fn may_show(&self, level: LogLevel) -> bool {
        std::iter::once(self.everything)
            .chain(self.components.iter().map(|(_, lowest)| *lowest))
            .any(|lowest| lowest.is_some_and(|lowest| level >= lowest))
    }
}

/// A level as the filter text writes it; `off` is no level at all.
fn level(text: &str) -> Result<Option<LogLevel>, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("off") {
        return Ok(None);
    }
    text.parse::<LogLevel>()
        .map(Some)
        .map_err(|_| format!("{text:?} is not a log level; use trace, debug, info, warn, error or off"))
}

/// Where console lines go, and which records become one.
pub struct Console {
    filter: ConsoleFilter,
    write: Box<dyn Fn(&str) + Send + Sync>,
    /// A level for everything chosen in the settings while the process runs, in place of the
    /// filter's: the rank of the level plus one, or 0 for none.
    chosen: std::sync::atomic::AtomicU8,
}

impl std::fmt::Debug for Console {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Console").field("filter", &self.filter).finish_non_exhaustive()
    }
}

impl Console {
    /// A console on standard error.
    pub fn stderr(filter: ConsoleFilter) -> Self {
        Self::to(filter, |line| {
            // Nobody can be told that standard error is closed.
            let _ = std::io::stderr().lock().write_all(line.as_bytes());
        })
    }

    /// A console that hands every line, ending with its line break, to `write`.
    pub fn to(filter: ConsoleFilter, write: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self { filter, write: Box::new(write), chosen: std::sync::atomic::AtomicU8::new(0) }
    }

    fn chosen(&self) -> Option<LogLevel> {
        match self.chosen.load(std::sync::atomic::Ordering::Relaxed) {
            1 => Some(LogLevel::Trace),
            2 => Some(LogLevel::Debug),
            3 => Some(LogLevel::Info),
            4 => Some(LogLevel::Warn),
            5 => Some(LogLevel::Error),
            _ => None,
        }
    }

    fn may_show(&self, level: LogLevel) -> bool {
        match self.chosen() {
            Some(lowest) => level >= lowest,
            None => self.filter.may_show(level),
        }
    }

    /// The database's own detail is shown only when the settings ask for it (`sql`) or the
    /// filter names it: a low level for everything does not bury the rest in statements.
    fn shows(&self, logger: &str, level: LogLevel, sql: bool) -> bool {
        let chosen = self.chosen();
        if is_sql(logger)
            && level < LogLevel::Info
            && !sql
            && (chosen.is_some() || !self.filter.names(logger))
        {
            return false;
        }
        match chosen {
            Some(lowest) => level >= lowest,
            None => self.filter.shows(logger, level),
        }
    }
}

/// What happens to records meant for the stored log.
enum Stored {
    /// There is no stored log yet: records wait, up to a limit, and the surplus is counted.
    Waiting {
        records: Vec<Entry>,
        dropped: u64,
    },
    Connected(LogLayer),
    /// The stored log was taken away again; records for it are not kept.
    Gone,
}

struct Inner {
    console: Option<Console>,
    stored: RwLock<Stored>,
}

/// The `tracing` layer of a process: console and stored log, fed with the same cleansed
/// records. Cheap to clone; every clone is the same log.
#[derive(Clone)]
pub struct ProcessLog {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for ProcessLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stored = match &*self.inner.stored.read().unwrap_or_else(|e| e.into_inner()) {
            Stored::Waiting { records, .. } => format!("waiting with {} records", records.len()),
            Stored::Connected(_) => "connected".to_string(),
            Stored::Gone => "gone".to_string(),
        };
        f.debug_struct("ProcessLog").field("console", &self.inner.console).field("stored", &stored).finish()
    }
}

impl ProcessLog {
    /// A log with the given console, or none, and no stored log yet: records for it wait
    /// until [`ProcessLog::connect`].
    pub fn new(console: Option<Console>) -> Self {
        let waiting = Stored::Waiting { records: Vec::new(), dropped: 0 };
        Self { inner: Arc::new(Inner { console, stored: RwLock::new(waiting) }) }
    }

    /// Connects the stored log. The records that waited go to it first, in the order they
    /// were reported and with the time they were reported at, as far as its levels take them;
    /// everything reported from now on follows. Returns how many waiting records it took.
    ///
    /// Records that found no room while waiting are counted in the stored log as dropped.
    pub fn connect(&self, layer: LogLayer) -> usize {
        // Held while the waiting records are handed over, so that nothing reported meanwhile
        // gets in front of them.
        let mut stored = self.inner.stored.write().unwrap_or_else(|e| e.into_inner());
        let mut taken = 0;
        if let Stored::Waiting { records, dropped } = std::mem::replace(&mut *stored, Stored::Gone) {
            for entry in records {
                if layer.wants(entry.level) {
                    layer.take(entry);
                    taken += 1;
                }
            }
            if dropped > 0 {
                layer.count_dropped(dropped);
            }
        }
        *stored = Stored::Connected(layer);
        taken
    }

    /// Takes the stored log away again and returns it, if one was connected. Records
    /// reported afterwards reach the console only.
    pub fn disconnect(&self) -> Option<LogLayer> {
        let mut stored = self.inner.stored.write().unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *stored, Stored::Gone) {
            Stored::Connected(layer) => Some(layer),
            Stored::Waiting { .. } | Stored::Gone => None,
        }
    }

    /// Sets the console's level for everything while the process runs; `None` goes back to
    /// the level and filter it was started with.
    pub fn set_console_level(&self, level: Option<LogLevel>) {
        if let Some(console) = &self.inner.console {
            let value = match level {
                None => 0,
                Some(LogLevel::Trace) => 1,
                Some(LogLevel::Debug) => 2,
                Some(LogLevel::Info) => 3,
                Some(LogLevel::Warn) => 4,
                Some(LogLevel::Error) => 5,
            };
            console.chosen.store(value, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Whether a record of this level would be kept for the stored log.
    fn stored_wants(&self, level: LogLevel) -> bool {
        match &*self.inner.stored.read().unwrap_or_else(|e| e.into_inner()) {
            // The levels are settings in a database that is not open yet; they are applied
            // when the records are handed over.
            Stored::Waiting { .. } => true,
            // Reported while a record was being written: see `LogLayer::on_event`.
            Stored::Connected(layer) => WRITING.try_with(|_| ()).is_err() && layer.wants(level),
            Stored::Gone => false,
        }
    }

    /// Whether the settings ask for the database's own detail; not known, and so no, until the
    /// stored log is connected.
    fn takes_sql(&self) -> bool {
        match &*self.inner.stored.read().unwrap_or_else(|e| e.into_inner()) {
            Stored::Connected(layer) => layer.takes_sql(),
            Stored::Waiting { .. } | Stored::Gone => false,
        }
    }

    fn store(&self, entry: Entry) {
        {
            let stored = self.inner.stored.read().unwrap_or_else(|e| e.into_inner());
            match &*stored {
                Stored::Connected(layer) => return layer.take(entry),
                Stored::Gone => return,
                Stored::Waiting { .. } => {}
            }
        }
        let mut stored = self.inner.stored.write().unwrap_or_else(|e| e.into_inner());
        match &mut *stored {
            Stored::Waiting { records, .. } if records.len() < DEFAULT_QUEUE_CAPACITY => records.push(entry),
            Stored::Waiting { dropped, .. } => *dropped += 1,
            // Connected between the two looks.
            Stored::Connected(layer) => layer.take(entry),
            Stored::Gone => {}
        }
    }
}

impl<S: tracing::Subscriber> Layer<S> for ProcessLog {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        let level = level_of(event.metadata().level());
        let console = self.inner.console.as_ref().filter(|console| console.may_show(level));
        let stored = self.stored_wants(level);
        if console.is_none() && !stored {
            return;
        }
        // The one place an event becomes something a target is given.
        let entry = Entry::of(event);
        if let Some(console) = console
            && console.shows(&entry.logger, entry.level, self.takes_sql())
        {
            (console.write)(&entry.console_line());
        }
        if stored {
            self.store(entry);
        }
    }
}
