use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

/// The event sent across the bus when a new record is written.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum BusEvent {
        RangeUpdate { seq: u64, offset: u64, length: u64 },
        Checkpoint { last_seq: u64 },
}

#[derive(Debug)]
#[allow(dead_code)] // InMemoryBus never fails; these are for the future Redis bus.
pub enum BusError {
    PublishFailed(String),
    SubscribeFailed(String),
}

/// The trait defining our message bus. 
/// Swapping this for real Redis later requires zero changes to handlers.
pub trait RangeUpdateBus: Send + Sync {
    fn publish(&self, event: BusEvent) -> Result<(), BusError>;
    fn subscribe(&self) -> broadcast::Receiver<BusEvent>;
}

/// InMemoryBus uses tokio::sync::broadcast to fan out events to all listeners.
pub struct InMemoryBus {
    sender: broadcast::Sender<BusEvent>,
}

impl InMemoryBus {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self { sender }
    }
}

impl RangeUpdateBus for InMemoryBus {
    fn publish(&self, event: BusEvent) -> Result<(), BusError> {
        // If there are no active receivers, we ignore the error.
        // The write still succeeded, we just don't have anyone listening right now.
        let _ = self.sender.send(event);
        Ok(())
    }

    fn subscribe(&self) -> broadcast::Receiver<BusEvent> {
        self.sender.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_publish_and_subscribe() {
        let bus = InMemoryBus::new(10);
        let mut rx = bus.subscribe();

        let event = BusEvent::RangeUpdate { seq: 1, offset: 0, length: 10 };
        bus.publish(event.clone()).unwrap();

        let received = rx.recv().await.unwrap();
        assert_eq!(received, event);
    }

    #[tokio::test]
    async fn test_multiple_subscribers() {
        let bus = InMemoryBus::new(10);
        let mut rx1 = bus.subscribe();
        let mut rx2 = bus.subscribe();

        let event = BusEvent::Checkpoint { last_seq: 5 };
        bus.publish(event.clone()).unwrap();

        assert_eq!(rx1.recv().await.unwrap(), event);
        assert_eq!(rx2.recv().await.unwrap(), event);
    }

    #[tokio::test]
    
    async fn test_publish_with_no_subscribers_does_not_panic() {
        let bus = InMemoryBus::new(10);
        let event = BusEvent::RangeUpdate { seq: 1, offset: 0, length: 10 };
        
        // This should not panic even though there are zero listeners
        let result = bus.publish(event);
        assert!(result.is_ok());
    }
}