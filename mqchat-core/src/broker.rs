use crate::model::*;
use std::collections::{HashMap, HashSet, VecDeque};
use chrono::{Duration, Utc};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum BrokerError {
    #[error("User not found: {0}")]
    UserNotFound(String),
    #[error("Room not found: {0}")]
    RoomNotFound(String),
    #[error("Delivery not found: {0}")]
    DeliveryNotFound(String),
    #[error("Invalid operation: {0}")]
    InvalidOperation(String),
}

#[derive(Debug)]
pub struct Broker {
    pub users: HashMap<String, User>,
    pub rooms: HashMap<String, Room>,
    pub memberships: HashMap<String, HashSet<String>>, // RoomId -> Set<UserId>
    pub messages: HashMap<String, Message>,
    pub deliveries: HashMap<String, Delivery>,
    pub user_queues: HashMap<String, VecDeque<String>>, // UserId -> Queue of DeliveryId
    pub dlq: HashMap<String, Vec<String>>,              // UserId -> List of DeliveryId
}

impl Default for Broker {
    fn default() -> Self {
        Self::new()
    }
}

impl Broker {
    pub fn new() -> Self {
        Self {
            users: HashMap::new(),
            rooms: HashMap::new(),
            memberships: HashMap::new(),
            messages: HashMap::new(),
            deliveries: HashMap::new(),
            user_queues: HashMap::new(),
            dlq: HashMap::new(),
        }
    }

    pub fn create_user(&mut self, name: String) -> User {
        let user = User::new(name);
        self.users.insert(user.id.clone(), user.clone());
        self.user_queues.insert(user.id.clone(), VecDeque::new());
        self.dlq.insert(user.id.clone(), Vec::new());
        user
    }

    pub fn create_room(&mut self, name: String, created_by: String) -> Result<Room, BrokerError> {
        if !self.users.contains_key(&created_by) {
            return Err(BrokerError::UserNotFound(created_by));
        }
        let room = Room::new(name, created_by);
        self.rooms.insert(room.id.clone(), room.clone());
        self.memberships.insert(room.id.clone(), HashSet::new());
        Ok(room)
    }

    pub fn join_room(&mut self, room_id: String, user_id: String) -> Result<(), BrokerError> {
        if !self.rooms.contains_key(&room_id) {
            return Err(BrokerError::RoomNotFound(room_id));
        }
        if !self.users.contains_key(&user_id) {
            return Err(BrokerError::UserNotFound(user_id));
        }
        self.memberships
            .entry(room_id)
            .or_default()
            .insert(user_id);
        Ok(())
    }

    pub fn get_room_members(&self, room_id: &str) -> Result<Vec<User>, BrokerError> {
        if !self.rooms.contains_key(room_id) {
            return Err(BrokerError::RoomNotFound(room_id.to_string()));
        }
        let member_ids = self.memberships.get(room_id).cloned().unwrap_or_default();
        let members = member_ids
            .iter()
            .filter_map(|uid| self.users.get(uid).cloned())
            .collect();
        Ok(members)
    }

    pub fn publish_message(
        &mut self,
        room_id: String,
        sender_id: String,
        body: String,
    ) -> Result<(Message, Vec<Delivery>), BrokerError> {
        if !self.rooms.contains_key(&room_id) {
            return Err(BrokerError::RoomNotFound(room_id));
        }
        if !self.users.contains_key(&sender_id) {
            return Err(BrokerError::UserNotFound(sender_id));
        }

        let message = Message::new(room_id.clone(), sender_id, body);
        self.messages.insert(message.id.clone(), message.clone());

        let member_ids = self
            .memberships
            .get(&room_id)
            .cloned()
            .unwrap_or_default();

        let mut created_deliveries = Vec::new();
        let deadline_duration = Duration::hours(24); // Configurable?

        for member_id in member_ids {
            let delivery = Delivery::new(
                message.id.clone(),
                room_id.clone(),
                member_id.clone(),
                deadline_duration,
            );
            self.deliveries
                .insert(delivery.id.clone(), delivery.clone());
            self.user_queues
                .entry(member_id)
                .or_default()
                .push_back(delivery.id.clone());
            created_deliveries.push(delivery);
        }

        Ok((message, created_deliveries))
    }

    pub fn pull_deliveries(
        &mut self,
        user_id: String,
        max_count: usize,
    ) -> Result<Vec<Delivery>, BrokerError> {
        if !self.users.contains_key(&user_id) {
            return Err(BrokerError::UserNotFound(user_id));
        }

        let mut result = Vec::new();
        let now = Utc::now();
        let queue = self.user_queues.entry(user_id).or_default();

        // Iterate and pick eligible deliveries
        // We need to mutate the delivery state, so we need to look up by ID
        // Since we are iterating the queue (VecDeque), we can iterate indices or clone IDs
        let mut ids_to_process = Vec::new();
        
        for delivery_id in queue.iter() {
            if let Some(delivery) = self.deliveries.get(delivery_id) {
                if delivery.available_at <= now
                    && (delivery.state == DeliveryState::Pending
                        || delivery.state == DeliveryState::Retrying)
                {
                    ids_to_process.push(delivery_id.clone());
                    if ids_to_process.len() >= max_count {
                        break;
                    }
                }
            }
        }

        for id in ids_to_process {
            if let Some(delivery) = self.deliveries.get_mut(&id) {
                delivery.state = DeliveryState::InFlight;
                delivery.attempts += 1;
                delivery.updated_at = now;
                // Visibility timeout 30s
                delivery.available_at = now + Duration::seconds(30); 
                result.push(delivery.clone());
            }
        }

        Ok(result)
    }

    pub fn ack_delivery(&mut self, delivery_id: String, user_id: String) -> Result<(), BrokerError> {
        let delivery = self
            .deliveries
            .get_mut(&delivery_id)
            .ok_or(BrokerError::DeliveryNotFound(delivery_id.clone()))?;

        if delivery.to_user_id != user_id {
            return Err(BrokerError::InvalidOperation(
                "Cannot ack delivery for another user".to_string(),
            ));
        }

        if delivery.state == DeliveryState::Acked {
            return Ok(()); // Idempotent
        }

        delivery.state = DeliveryState::Acked;
        delivery.updated_at = Utc::now();

        // Remove from user_queue
        if let Some(queue) = self.user_queues.get_mut(&user_id) {
            if let Some(pos) = queue.iter().position(|x| *x == delivery_id) {
                queue.remove(pos);
            }
        }

        Ok(())
    }
    
    // Call this periodically to handle Timeouts (InFlight -> Retrying/DLQ)
    pub fn tick_timeouts(&mut self) -> Vec<String> {
        let now = Utc::now();
        let mut changed_ids = Vec::new();
        
        // This is O(N) over all deliveries, might be slow if many. 
        // For a lab, it's fine. 
        // Optimized way: Use a priority queue sorted by available_at/deadline_at.
        
        // We need a list of IDs to mutate to avoid borrow checker issues
        let all_ids: Vec<String> = self.deliveries.keys().cloned().collect();

        for id in all_ids {
            // Unsafe split borrow or multiple lookups... handled by re-get_mut
            if let Some(delivery) = self.deliveries.get_mut(&id) {
                let mut changed = false;
                
                // Check DLQ Deadline
                if delivery.state != DeliveryState::Acked && delivery.state != DeliveryState::Dlq {
                    if now > delivery.deadline_at || delivery.attempts > 10 {
                         delivery.state = DeliveryState::Dlq;
                         delivery.last_error = Some("Deadline or Max Attempts exceeded".to_string());
                         delivery.updated_at = now;
                         
                         // Move from Queue to DLQ list
                         let user_id = delivery.to_user_id.clone();
                         if let Some(queue) = self.user_queues.get_mut(&user_id) {
                             if let Some(pos) = queue.iter().position(|x| *x == id) {
                                 queue.remove(pos);
                             }
                         }
                         self.dlq.entry(user_id).or_default().push(id.clone());
                         changed = true;
                    }
                }
                
                // Check Visibility Timeout (InFlight -> Retrying)
                if !changed && delivery.state == DeliveryState::InFlight && now > delivery.available_at {
                     delivery.state = DeliveryState::Retrying;
                     delivery.updated_at = now;
                     delivery.last_error = Some("Visibility timeout".to_string());
                     changed = true;
                }
                
                if changed {
                    changed_ids.push(id);
                }
            }
        }
        
        changed_ids
    }

    pub fn requeue_dlq(&mut self, user_id: String, delivery_id: String) -> Result<(), BrokerError> {
        // Find in DLQ list
        if let Some(dlq_list) = self.dlq.get_mut(&user_id) {
            if let Some(pos) = dlq_list.iter().position(|x| *x == delivery_id) {
                dlq_list.remove(pos);
                
                // Reset state
                if let Some(d) = self.deliveries.get_mut(&delivery_id) {
                    d.state = DeliveryState::Pending;
                    d.attempts = 0;
                    d.available_at = Utc::now();
                    d.updated_at = Utc::now();
                    d.last_error = None;
                    d.deadline_at = Utc::now() + Duration::hours(24);
                }

                // Push back to user_queues
                self.user_queues.entry(user_id).or_default().push_back(delivery_id);
                return Ok(());
            }
        }
        Err(BrokerError::DeliveryNotFound("In DLQ".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flow() {
        let mut broker = Broker::new();

        // 1. Create Users
        let alice = broker.create_user("Alice".to_string());
        let bob = broker.create_user("Bob".to_string());

        // 2. Create Room
        let room = broker.create_room("General".to_string(), alice.id.clone()).unwrap();

        // 3. Join Room
        broker.join_room(room.id.clone(), alice.id.clone()).unwrap();
        broker.join_room(room.id.clone(), bob.id.clone()).unwrap();

        // 4. Publish Message
        let (msg, deliveries) = broker
            .publish_message(room.id.clone(), alice.id.clone(), "Hello".to_string())
            .unwrap();

        assert_eq!(deliveries.len(), 2); // Alice and Bob both get it

        // 5. Pull (Bob)
        let pulled = broker.pull_deliveries(bob.id.clone(), 10).unwrap();
        assert_eq!(pulled.len(), 1);
        let delivery_id = pulled[0].id.clone();
        
        // Check state
        let d = broker.deliveries.get(&delivery_id).unwrap();
        assert_eq!(d.state, DeliveryState::InFlight);

        // 6. Ack (Bob)
        broker.ack_delivery(delivery_id.clone(), bob.id.clone()).unwrap();
        
        // Check state
        let d = broker.deliveries.get(&delivery_id).unwrap();
        assert_eq!(d.state, DeliveryState::Acked);
        
        // Check Queue (should be empty)
        let q = broker.user_queues.get(&bob.id).unwrap();
        assert!(q.is_empty());
    }
    
    #[test]
    fn test_visibility_timeout() {
         let mut broker = Broker::new();
         let alice = broker.create_user("Alice".to_string());
         let room = broker.create_room("General".to_string(), alice.id.clone()).unwrap();
         broker.join_room(room.id.clone(), alice.id.clone()).unwrap();
         
         let (_, deliveries) = broker.publish_message(room.id.clone(), alice.id.clone(), "Msg".to_string()).unwrap();
         let d_id = deliveries[0].id.clone();
         
         // Pull
         let _ = broker.pull_deliveries(alice.id.clone(), 1).unwrap();
         
         // Fast forward time? 
         // Since we use Utc::now(), we can't easily mock time without a trait or modifying the struct.
         // For this simple lab, we can just manually set `available_at` in the test.
         
         if let Some(d) = broker.deliveries.get_mut(&d_id) {
             d.available_at = Utc::now() - Duration::seconds(1); // Past
         }
         
         let changed = broker.tick_timeouts();
         assert!(changed.contains(&d_id));
         
         let d = broker.deliveries.get(&d_id).unwrap();
         assert_eq!(d.state, DeliveryState::Retrying);
         
         // Should be pullable again
         let pulled = broker.pull_deliveries(alice.id.clone(), 1).unwrap();
         assert_eq!(pulled.len(), 1);
         assert_eq!(pulled[0].id, d_id);
    }
}
