//! Core → UI events. Each transport subscribes and relays them (Tauri events in the app, a
//! WebSocket in the dev-only test server).

use serde_json::Value;
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct Events(broadcast::Sender<Value>);

impl Events {
    pub fn new() -> Self {
        Self(broadcast::channel(512).0)
    }
    /// Sends an event to every connected UI; nobody listening is fine.
    pub fn emit(&self, ev: Value) {
        let _ = self.0.send(ev);
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Value> {
        self.0.subscribe()
    }
}

impl Default for Events {
    fn default() -> Self {
        Self::new()
    }
}
