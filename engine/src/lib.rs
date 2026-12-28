//! Carbon's engine: capture, history, paste and snippet expansion. No windows in here; anything the
//! interface should know about goes through [`Bus`].
#![allow(clippy::all, unsafe_op_in_unsafe_fn, unused_unsafe, dead_code)]
pub mod agents;
mod aim;
pub mod db;
pub mod drag;
pub mod expansion;
pub mod history;
pub mod icons;
pub mod inspect;
pub mod markdown;
pub mod net;
pub mod ocr;
pub mod page;
pub mod spot;
pub mod paste;
pub mod paths;
pub mod place;
pub mod queue;
pub mod remind;
pub mod rich;
pub mod sensitive;
pub mod settings;
pub mod system;
pub mod table;
pub mod template;
pub mod titles;
pub mod toast;
pub mod typing;
pub mod watcher;
pub mod work;

use crate::template::Ask;
use std::collections::HashMap;
use std::sync::{Arc, mpsc::Sender};

pub enum Event {
    /// A clip was added, merged or moved to the top.
    Clip(db::ClipItem),
    SnippetsChanged,
    /// The paste queue moved on.
    Queue,
    ExpansionStatus,
    /// A snippet needs values before it can be pasted. `None` cancels.
    Ask(Vec<Ask>, Sender<Option<HashMap<String, String>>>),
}

/// Sends events to the interface from any thread and wakes it.
#[derive(Clone)]
pub struct Bus(Arc<dyn Fn(Event) + Send + Sync>);
impl Bus {
    pub fn new(f: impl Fn(Event) + Send + Sync + 'static) -> Bus { Bus(Arc::new(f)) }
    pub fn send(&self, e: Event) { (self.0)(e) }
}
